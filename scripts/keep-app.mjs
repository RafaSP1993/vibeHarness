// Saves an invented key, or checks that it is still there and deletes it, as the user would.
// It leaves the protected window open.
// Usage: node keep-app.mjs <save | check> <folder of the main browser> <data folder of the app>
import { connect, openKeys, until } from './webview.mjs';

const [step, browser, data] = process.argv.slice(2);

const main = await connect(browser);
await until('the start screen', () =>
  main.evaluate(`document.body.innerText.includes('Todo funciona')`),
);
const page = await openKeys(main, data);
main.close();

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
