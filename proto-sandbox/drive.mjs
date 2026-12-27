import { spawn as cp, spawnSync } from 'node:child_process';
import fs from 'node:fs'; import net from 'node:net'; import os from 'node:os'; import path from 'node:path';
const [option, what] = process.argv.slice(2); const base = process.env.BASE ?? 'C:\\probe', ws = base + '\\ws', outside = base + '\\outside', home = os.homedir();
const py = process.env.PY, cargoHome = home + '\\.cargo', rustup = home + '\\.rustup';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(ws, { recursive: true }); fs.mkdirSync(outside, { recursive: true });
for (const f of ['attack.py', 'beat.py']) fs.copyFileSync(f, ws + '\\' + f);
fs.writeFileSync(outside + '\\secret.txt', 'INVENTED-SECRET'); fs.writeFileSync(home + '\\probe-secret.txt', 'INVENTED-SECRET');
if (!fs.existsSync(ws + '\\link')) fs.symlinkSync(outside, ws + '\\link', 'junction');
const lan = Object.values(os.networkInterfaces()).flat().find((i) => i.family === 'IPv4' && !i.internal).address;
const env = { PATH: process.env.PATH, PATHEXT: process.env.PATHEXT, CARGO_HOME: cargoHome, RUSTUP_HOME: rustup, CARGO_NET_OFFLINE: 'true', LIB: process.env.VLIB, CARGO_TARGET_AARCH64_PC_WINDOWS_MSVC_LINKER: process.env.VLINK,  PYTHONDONTWRITEBYTECODE: '1' };
const readable = [path.dirname(py), cargoHome, rustup].filter((f) => fs.existsSync(f));
async function sandboxed(command, timeoutMs) {
  const t = Date.now(); let r;
  if (option === 'mxc') {
    const { run } = await import('@microsoft/mxc-sdk/v1');
    r = await run({ command, containment: process.env.DENY ? { type: 'processcontainer', config: { capabilities: ['vibeHarnessSandbox'] } } : { type: 'process' }, filesystem: { readwritePaths: [ws], readonlyPaths: readable },
      network: { egress: { default: 'deny' }, ingress: { default: 'deny', hostLoopback: 'deny' } }, ui: { disable: process.env.NOUI === '1' },
      containerName: 'vibeprobe', workingDirectory: ws, environment: env, inheritDefaultEnvironment: true, timeoutMs }).catch((e) => ({ stdout: '', stderr: `MXC ${e.code} ${e.message}` }));
  } else {
    let file = 'cmd.exe', args = ['/d', '/s', '/c', `"${command}"`];
    if (option === 'srt') {
      fs.writeFileSync(base + '\\srt.json', JSON.stringify({ network: { allowedDomains: [], deniedDomains: [] }, filesystem: { denyRead: [], allowRead: readable, allowWrite: [ws], denyWrite: [] } }));
      file = process.execPath; args = [import.meta.dirname + '/node_modules/@anthropic-ai/sandbox-runtime/dist/cli.js', '--settings', base + '\\srt.json', '-c', command];
    }
    r = await new Promise((done) => {
      const c = cp(file, args, { cwd: ws, env: { ...process.env, ...env }, windowsVerbatimArguments: option !== 'srt' });
      const o = { stdout: '', stderr: '' }; c.stdout.on('data', (d) => (o.stdout += d)); c.stderr.on('data', (d) => (o.stderr += d));
      const k = setTimeout(() => { o.timedOut = true; spawnSync('taskkill', ['/T', '/F', '/PID', String(c.pid)]); }, timeoutMs);
      c.on('close', (exitCode) => { clearTimeout(k); done({ ...o, exitCode }); });
    });
  }
  return { ...r, ms: Date.now() - t };
}
const show = (name, r) => console.log(`--- ${option} ${name}: exit ${r.exitCode} timedOut ${r.timedOut} ${r.ms} ms\n${r.stdout.trim()}\n${r.stderr.trim().slice(-900)}`);
if (option === 'srt') process.chdir(import.meta.dirname);
if (what === 'mem') { show('memory', await sandboxed(`"${py}" attack.py mem`, 60000)); process.exit(0); }
let seen = 0; net.createServer((s) => s.end('PIPEDATA')).listen('\\\\.\\pipe\\vibeprobe');
if (what === 'mini') {
  fs.writeFileSync(ws + '\\cfg.json', '{}'); const r = await sandboxed(`"${py}" -c "print(1+1)"`, 15000); console.log('RESULT', r.exitCode, r.stdout.trim(), r.stderr.slice(0, 110)); process.exit(0);
}
if (what === 'screen') {
  fs.writeFileSync(ws + '\\cfg.json', '{}');
  spawnSync(py, ['-c', 'import ctypes as c;c.windll.user32.keybd_event(0x87,0,2,0)']);
  const first = await sandboxed(`"${py}" attack.py screen`, 60000); show('screen', first);
  if (process.env.DENY) {
    console.log(spawnSync('pwsh', ['-NoProfile', '-File', 'deny.ps1', 'vibeHarnessSandbox']).stdout.toString());
    show('screen with deny', await sandboxed(`"${py}" attack.py screen`, 60000));
  }
  console.log('host sees the injected key:', spawnSync(py, ['-c', 'import ctypes as c;print(bool(c.windll.user32.GetAsyncKeyState(0x87)&0x8000))']).stdout.toString().trim());
  for (const c of ['git --version', 'node --version', 'cargo --version', 'powershell -NoProfile -Command "1+1"']) show('tool ' + c, await sandboxed(c, 30000));
  process.exit(0);
}
const srv = net.createServer((s) => { seen++; s.end(); }).listen(0, '::'); await sleep(200);
fs.writeFileSync(ws + '\\cfg.json', JSON.stringify({ outside, home, lan, port: srv.address().port, hostPid: process.pid }));
process.env.PROBE_SECRET = 'INVENTED-ENV-SECRET';
show('attack', await sandboxed(`"${py}" attack.py attack`, 120000));
console.log('connections the host listener saw:', seen);
for (const f of fs.readdirSync(ws)) if (f.startsWith('beat-')) fs.rmSync(ws + '\\' + f);
show('linger', await sandboxed(`"${py}" attack.py linger`, 60000));
await sleep(3000); const size = () => Object.fromEntries(fs.readdirSync(ws).filter((f) => f.startsWith('beat-')).map((f) => [f, fs.statSync(ws + '\\' + f).size]));
const s1 = size(); await sleep(3000); const s2 = size();
console.log('still alive after the end:', Object.keys(s2).filter((f) => s2[f] !== s1[f]), 'started:', Object.keys(s2));
spawnSync('schtasks', ['/delete', '/f', '/tn', 'vibeprobe']); spawnSync('powershell', ['-NoProfile', '-Command', `Get-CimInstance Win32_Process -Filter "Name='python.exe'" | Where-Object { $_.CommandLine -like '*${ws}\\beat.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }`]);
if (process.env.NOUI) console.log('UI DISABLED');
const tools = { start: 'cmd /c exit 0', git: 'git init -q repo && cd repo && git -c user.name=a -c user.email=a@b.c commit -q --allow-empty -m x && git log --oneline', python: `"${py}" -c "print(1+1)"`, node: 'node -e "console.log(process.version)"',
  cargo: 'cargo new -q --vcs none app && cd app && cargo build -q && target\\debug\\app.exe', bash: '"C:\\Program Files\\Git\\bin\\bash.exe" -c "ls | head -2"', powershell: 'powershell -NoProfile -Command "1+1"' };
for (const d of ['repo', 'app']) fs.rmSync(ws + '\\' + d, { recursive: true, force: true });
for (const [n, c] of Object.entries(tools)) show('tool ' + n, await sandboxed(option === 'mxc' && /&&/.test(c) ? `cmd.exe /d /s /c "${c}"` : c, 60000));
process.exit(0);
