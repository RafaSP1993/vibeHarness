// Saves an invented key, or checks that it is still there and deletes it, as the user would.
// It leaves the protected window open.
// Usage: node keep-app.mjs <save | check> <folder of the main browser> <data folder of the app>
import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';

import { connect, invoke, until } from './webview.mjs';

const [step, browser, data] = process.argv.slice(2);

const main = await connect(browser);
await until('the start screen', () =>
  main.evaluate(`document.body.innerText.includes('Todo funciona')`),
);
assert.equal(await main.evaluate(invoke('protected_open', { section: 'keys' })), 'ok');
main.close();

const profiles = join(data, 'protected');
const [profile] = await until('the protected profile', () => {
  const found = readdirSync(profiles);
  return found.length === 1 && found;
});
const page = await connect(join(profiles, profile));
const mistral = `document.querySelector('#key-mistral').closest('form')`;
const shows = (text) =>
  until(`"${text}"`, () => page.evaluate(`${mistral}.innerText.includes('${text}')`));

if (step === 'save') {
  await shows('Sin clave');
  await page.evaluate(`document.querySelector('#key-mistral').value = 'INVENTED-KEY';
    ${mistral}.requestSubmit()`);
}
await shows('Clave guardada');
if (step === 'check') {
  await page.evaluate(`${mistral}.querySelector('.btn-outline-danger').click()`);
  await shows('Sin clave');
}
page.close();
console.log(`ok: ${step}`);
