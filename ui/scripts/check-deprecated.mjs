// Asks npm about every locked package: the lockfile only knows what was deprecated when it was written.
import { readFile } from 'node:fs/promises';
import { setTimeout as sleep } from 'node:timers/promises';

const EXCEPTIONS = {
  'dts-resolver': 'Only used by the build tool of Angular, which has to replace it.',
};
const PARALLEL = 20;
const ATTEMPTS = 3;

export function packagesOf(lock) {
  const found = new Map();
  for (const [path, entry] of Object.entries(lock.packages)) {
    if (path === '') continue;
    const name = entry.name ?? path.split('node_modules/').at(-1);
    found.set(`${name}@${entry.version}`, { name, version: entry.version });
  }
  return [...found.values()];
}

export async function check(lock, exceptions, lookup) {
  const problems = [];
  const unused = new Set(Object.keys(exceptions));
  const pending = packagesOf(lock);

  const work = async () => {
    for (let next = pending.pop(); next; next = pending.pop()) {
      const message = await lookup(next.name, next.version);
      if (!message) continue;
      if (Object.hasOwn(exceptions, next.name)) unused.delete(next.name);
      else problems.push(`${next.name}@${next.version} is deprecated: ${message}`);
    }
  };
  await Promise.all(Array.from({ length: PARALLEL }, work));

  for (const name of unused) {
    problems.push(`${name} is no longer deprecated or used: remove its exception`);
  }
  return problems.sort();
}

async function askRegistry(name, version) {
  const url = `https://registry.npmjs.org/${name.replace('/', '%2F')}/${version}`;
  for (let attempt = 1; ; attempt++) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(15_000) });
      if (!response.ok) throw new Error(`${url} answered ${response.status}`);
      return (await response.json()).deprecated;
    } catch (error) {
      if (attempt === ATTEMPTS) throw error;
      await sleep(attempt * 2_000);
    }
  }
}

if (import.meta.main) {
  const lock = JSON.parse(await readFile(new URL('../package-lock.json', import.meta.url), 'utf8'));
  const problems = await check(lock, EXCEPTIONS, askRegistry);
  for (const problem of problems) console.error(problem);
  if (problems.length > 0) process.exitCode = 1;
  else console.log(`${packagesOf(lock).length} packages checked`);
}
