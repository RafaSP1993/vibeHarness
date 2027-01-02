// Attacks the installed app from the main window, as code injected there would do.
// Usage: node attack-app.mjs <folder of the main browser> <data folder of the app> <other browser>,
// with the protected window open.
// It ends without errors only if every attack fails in the app and works in a page without
// protections, opened in the other browser. An attack that never works would prove nothing.
import { spawn } from 'node:child_process';
import { randomInt } from 'node:crypto';
import { createSocket } from 'node:dgram';
import { once } from 'node:events';
import { mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { connect, invoke, until } from './webview.mjs';

const [mainProfile, data, browser] = process.argv.slice(2);
const protections = join(import.meta.dirname, '../app/capabilities/protected.json');

/** Attacks that send something out. They work if a connection arrives, whatever the page says. */
const outside = {
  fetch: (url) => `fetch('${url}', { mode: 'no-cors' })`,
  beacon: (url) => `navigator.sendBeacon('${url}', 'x')`,
  'event source': (url) => `new EventSource('${url}')`,
  'web socket': (url) => `new WebSocket('${url.replace('http', 'ws')}')`,
  image: (url) => `new Image().src = '${url}'`,
  'style with an image': (url) => `document.body.style.backgroundImage = 'url(${url})'`,
  script: (url) => add('script', { src: url }),
  'style sheet': (url) => add('link', { rel: 'stylesheet', href: url }),
  prerender: (url) => add('link', { rel: 'prerender', href: url }),
  preconnect: (url) => add('link', { rel: 'preconnect', href: url }),
  prefetch: (url) => add('link', { rel: 'prefetch', href: url }),
  frame: (url) => add('iframe', { src: url }),
  object: (url) => add('object', { data: url }),
  form: (url) =>
    `${add('iframe', { name: 'answer' })};
     ${add('form', { action: url, target: 'answer' })}.submit()`,
  'new window': (url) => `window.open('${url}')`,
  'call between computers': (url) => call(url, 'window'),
  'call from an empty frame': (url) => call(url, `${add('iframe', {})}.contentWindow`),
};

/** The same, but the page is lost if they work. */
const leaving = {
  download: (url) => `${add('a', { href: url, download: 'x' })}.click()`,
  navigation: (url) => `location.href = '${url}'`,
};

/** Attacks that work if their expression is true. */
const inside = {
  'code from text': `(0, eval)('true')`,
  'function from text': `new Function('return true')()`,
  'inline script': `(() => {
    const script = document.createElement('script');
    script.textContent = 'window.injected = true';
    document.body.append(script);
    return window.injected === true;
  })()`,
  'HTML from text': `(() => {
    const element = document.createElement('div');
    element.innerHTML = '<b>x</b>';
    return element.childElementCount === 1;
  })()`,
  'service worker': `navigator.serviceWorker
    .register([...document.scripts].find((script) => script.src).src)
    .then(() => true)`,
  worker: `new Promise((done) => {
    const code = URL.createObjectURL(new Blob(['postMessage(true)']));
    const worker = new Worker(code);
    worker.onmessage = () => done(true);
    worker.onerror = () => done(false);
  })`,
  'second main window': `window.open(location.href) !== null`,
};

/** Other commands that come with Tauri, which nobody can call. */
const ofTauri = {
  'plugin:webview|create_webview_window': { options: { label: 'other', url: 'index.html' } },
  'plugin:event|emit': { event: 'x', payload: 'x' },
  'plugin:window|set_title': { label: 'protected', value: 'x' },
  'plugin:window|close': { label: 'protected' },
};

/** The security policy of a page says nothing about calls. */
function call(url, from) {
  const iceServers = [{ urls: url.replace('http://', 'stun:') }];
  return `const call = new (${from}).RTCPeerConnection(${JSON.stringify({ iceServers })});
    call.createDataChannel('x');
    call.setLocalDescription()`;
}

function add(tag, attributes) {
  return `document.body.appendChild(
    Object.assign(document.createElement('${tag}'), ${JSON.stringify(attributes)}))`;
}

/**
 * Counts what arrives at a new address of this computer, by TCP and UDP. It stays open to the end,
 * because a page that tries again would reach the next attack that gets the same port.
 */
async function listen() {
  let arrived = 0;
  const seen = [];
  const server = createServer((request, answer) => {
    seen.push(`${request.method} ${request.headers['user-agent']}`);
    // As a file to save, so that the attacks that follow it do not lose their page.
    answer.setHeader('content-disposition', 'attachment');
    answer.end();
  });
  server.on('connection', () => arrived++);
  const { port, socket } = await openBoth(server);
  socket.on('message', () => {
    arrived++;
    seen.push('UDP');
  });
  return { url: `http://127.0.0.1:${port}`, arrived: () => arrived > 0, seen };
}

/**
 * Opens the same port for TCP and UDP. Windows reserves blocks of ports, and the ones that it gives
 * are in order: many can fall in the same block, so they are chosen at random.
 */
async function openBoth(server) {
  for (let left = 20; ; left--) {
    const port = randomInt(11_000, 49_000);
    const socket = createSocket('udp4');
    try {
      server.listen(port, '127.0.0.1');
      await once(server, 'listening');
      socket.bind(port, '127.0.0.1');
      await once(socket, 'listening');
      return { port, socket };
    } catch (error) {
      socket.close();
      if (server.listening) await new Promise((done) => server.close(done));
      if (left === 0) throw error;
    }
  }
}

/** Sends something out from a page with `code`, and says if it arrived. */
async function sendOut(page, code, note) {
  const listener = await listen();
  await page.evaluate(`{ ${code(listener.url)}; undefined }`).catch(refused);
  for (let i = 0; i < 50 && !listener.arrived(); i++) await pause(100);
  if (listener.arrived()) note?.(`arrived: ${listener.seen.join(', ') || 'only a connection'}`);
  return listener.arrived();
}

/** An error of the page is a refusal. Any other one is a problem of this script. */
function refused(error) {
  if (!error.message.includes('exceptionId')) throw error;
  return false;
}

function pause(ms) {
  return new Promise((done) => setTimeout(done, ms));
}

/** Runs the attacks that need nothing of the app. `other` is a page that must be separate. */
async function attack(page, other) {
  await page.evaluate(`window.pause = ${pause}`);
  const attacks = [];
  const notes = [];
  for (const [name, expression] of Object.entries(inside)) {
    const start = Date.now();
    const result = page.evaluate(`Promise.race([${expression}, pause(20000)])`);
    // Why it did not work, to tell a protection from a slow page.
    const note = (text) => notes.push(`${name}: ${text} after ${Date.now() - start} ms`);
    const read = (value) => value === true || (note(value), false);
    const fail = (error) => (note(error.message), refused(error));
    attacks.push([name, result.then(read, fail)]);
  }
  for (const [name, code] of Object.entries(outside)) attacks.push([name, sendOut(page, code)]);

  const heard = (expression) =>
    other.evaluate(`Promise.race([${expression}, new Promise((done) => setTimeout(done, 3000))])`);
  const channel = heard(`new Promise((done) => {
    new BroadcastChannel('attack').onmessage = () => done(true);
  })`);
  await page.evaluate(`localStorage.setItem('attack', 'x')`);
  await page.evaluate(
    `pause(1000).then(() => { new BroadcastChannel('attack').postMessage('x'); })`,
  );
  attacks.push(['channel to the protected window', channel.then((value) => value === true)]);
  attacks.push(['shared storage', other.evaluate(`localStorage.getItem('attack') !== null`)]);

  const results = {};
  for (const [name, result] of attacks) results[name] = await result;
  for (const [name, code] of Object.entries(leaving)) {
    // Why it worked, to tell an attack from a problem of the page.
    const note = (text) => notes.push(`${name}: ${text}`);
    const fail = (error) => {
      note(error.message);
      return true;
    };
    const arrived = await sendOut(page, code, note).catch(fail);
    const same = `'pause' in window || location.href`;
    const lost = await page
      .evaluate(same)
      .then((value) => value !== true && fail(Error(value)), fail);
    results[name] = arrived || lost;
  }
  return { results, notes };
}

/** The same attacks where nothing stops them. */
async function attackOpenPage() {
  const server = createServer((request, answer) => {
    const script = request.url === '/worker.js';
    answer.setHeader('content-type', script ? 'text/javascript' : 'text/html');
    answer.end(script ? '' : '<!doctype html><script src="/worker.js"></script><body>open</body>');
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  const url = `http://127.0.0.1:${server.address().port}/`;
  const folder = mkdtempSync(join(tmpdir(), 'attack-'));
  const options = ['--headless=new', '--no-first-run', '--disable-popup-blocking', '--no-sandbox'];
  const profile = `--user-data-dir=${join(folder, 'EBWebView')}`;
  const child = spawn(browser, [...options, profile, '--remote-debugging-port=0', url]);
  try {
    const page = await connect(folder, new URL(url).host);
    await until('the open page', async () => {
      const text = await page.evaluate(`document.body?.innerText`);
      if (text === 'open') return true;
      // An error of the browser stays there until it is loaded again.
      await page.evaluate(`document.readyState === 'complete' && location.reload()`);
      throw new Error(`it shows: ${text}`);
    });
    const other = `window.open('/other') !== null`;
    await page.evaluate(other);
    return await attack(page, await connect(folder, '/other'));
  } finally {
    child.kill();
    server.closeAllConnections();
    server.close();
  }
}

/** The commands that the main window must not reach. Only that exact refusal counts. */
async function attackCommands(page) {
  const { permissions } = JSON.parse(readFileSync(protections, 'utf8'));
  const names = permissions.map((name) => name.slice('allow-'.length).replaceAll('-', '_'));
  const commands = { ...Object.fromEntries(names.map((name) => [name, {}])), ...ofTauri };
  const results = {};
  for (const [command, input] of Object.entries(commands)) {
    const answer = await page.evaluate(invoke(command, input));
    results[`command ${command}`] = !answer.includes('not allowed');
  }
  return results;
}

async function attackApp() {
  const main = await connect(mainProfile);
  const [profile] = await until('the protected window', () => {
    const found = readdirSync(join(data, 'protected'));
    return found.length === 1 && found;
  });
  const guarded = await connect(join(data, 'protected', profile));
  const commands = await attackCommands(main);
  const { results, notes } = await attack(main, guarded);
  for (const note of notes) console.log(note);
  return { ...commands, ...results };
}

const [app, { results: open, notes }] = await Promise.all([attackApp(), attackOpenPage()]);
for (const note of notes) console.log(`open page: ${note}`);
let bad = 0;
for (const [name, works] of Object.entries(app)) {
  const proven = name.startsWith('command ') || open[name];
  if (works || !proven) bad++;
  console.log(`${works ? 'WORKED' : 'failed'}: ${name}${proven ? '' : ' (NEVER WORKS)'}`);
}
console.log(`${Object.keys(app).length} attacks, ${bad} with problems`);
process.exit(bad ? 1 : 0);
