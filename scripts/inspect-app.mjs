// Checks both windows of the installed app from the inside, through the browser's test port.
// Usage: node inspect-app.mjs <data folder of the app>
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const data = process.argv[2];

async function until(what, action) {
  let last;
  for (let i = 0; i < 40; i++) {
    try {
      const result = await action();
      if (result) return result;
    } catch (error) {
      last = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error(`${what} takes too long`, { cause: last });
}

/** Opens a connection to the only page of a browser profile. */
async function connect(profile) {
  const page = await until(`the page of ${profile}`, async () => {
    const port = readFileSync(join(profile, 'EBWebView', 'DevToolsActivePort'), 'utf8');
    const pages = await fetch(`http://127.0.0.1:${port.split('\n')[0]}/json`);
    return (await pages.json()).find((target) => target.type === 'page');
  });
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error('no connection with the page'));
  });
  let next = 0;
  const evaluate = (expression) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      const listen = ({ data: text }) => {
        const answer = JSON.parse(text);
        if (answer.id !== id) return;
        socket.removeEventListener('message', listen);
        const failed = answer.error ?? answer.result.exceptionDetails;
        if (failed) reject(new Error(JSON.stringify(failed)));
        else resolve(answer.result.result.value);
      };
      socket.addEventListener('message', listen);
      const params = { expression, awaitPromise: true, returnByValue: true };
      socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params }));
    });
  return { evaluate, close: () => socket.close() };
}

const invoke = (command, input = {}) =>
  `__TAURI_INTERNALS__.invoke('${command}', ${JSON.stringify(input)})
    .then(() => 'ok', (error) => 'refused: ' + JSON.stringify(error))`;
const htmlFromText = `(() => {
  try { document.createElement('div').innerHTML = '<b>x</b>'; return 'accepted'; }
  catch (error) { return error.name; }
})()`;

const main = await connect(data);
await until('the start screen', () =>
  main.evaluate(`document.body.innerText.includes('Todo funciona')`),
);
assert.equal(await main.evaluate(htmlFromText), 'TypeError');
await main.evaluate(`localStorage.setItem('mark', 'from the main window')`);
const open = invoke('protected_open', { section: 'keys' });
assert.deepEqual(await main.evaluate(`Promise.all([${open}, ${open}])`), ['ok', 'ok']);

const profiles = join(data, 'protected');
const [profile] = await until('the protected profile', () => {
  const found = readdirSync(profiles);
  return found.length === 1 && found;
});
const guarded = await connect(join(profiles, profile));
const title = `document.querySelector('h1')?.textContent`;
await until('the protected screen', () => guarded.evaluate(title));
assert.equal(await guarded.evaluate(title), 'Claves de los proveedores');
assert.equal(await guarded.evaluate(htmlFromText), 'TypeError');
assert.equal(await guarded.evaluate(`localStorage.getItem('mark')`), null);
for (const command of ['app_status', 'protected_open']) {
  const answer = await guarded.evaluate(invoke(command, { section: 'keys' }));
  assert.match(answer, /not allowed/, command);
}
main.close();
guarded.close();
console.log('ok: both windows work and are separate');
