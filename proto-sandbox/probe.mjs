import { getAvailableBackends, getPlatformSupport, probe, run } from '@microsoft/mxc-sdk/v1';
console.log(getPlatformSupport()); console.dir(getAvailableBackends(), { depth: 5 });
const r = { command: 'cmd.exe /d /c "whoami & whoami /groups & echo hello"', containment: { type: 'process' }, timeoutMs: 30000 };
console.dir(probe(r), { depth: 5 });
try { console.log(await run(r)); } catch (e) { console.log('RUN FAILED', e.code, e.message); }
