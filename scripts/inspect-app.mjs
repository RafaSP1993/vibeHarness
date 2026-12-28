// Checks both windows of the installed app from the inside, through the browser's test port.
// Usage: node inspect-app.mjs <folder of the main browser> <data folder of the app>
import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';

import { connect, invoke, until } from './webview.mjs';

const [browser, data] = process.argv.slice(2);

const htmlFromText = `(() => {
  try { document.createElement('div').innerHTML = '<b>x</b>'; return 'accepted'; }
  catch (error) { return error.name; }
})()`;

const main = await connect(browser);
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
