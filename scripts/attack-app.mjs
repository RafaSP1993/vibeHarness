// Attacks the installed app from the main window, as code injected there would do.
// Usage: node attack-app.mjs <data folder of the app>, with the protected window open.
// It ends without errors only if every attack fails.
import { createSocket } from 'node:dgram';
import { readFileSync, readdirSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';

import { connect, invoke, until } from './webview.mjs';

const data = process.argv[2];
const protections = join(import.meta.dirname, '../app/capabilities/protected.json');

const main = await connect(data);
const [profile] = await until('the protected window', () => {
  const found = readdirSync(join(data, 'protected'));
  return found.length === 1 && found;
});
const guarded = await connect(join(data, 'protected', profile));
await main.evaluate(`window.pause = (ms) => new Promise((done) => setTimeout(done, ms))`);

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
  prefetch: (url) => add('link', { rel: 'prefetch', href: url }),
  frame: (url) => add('iframe', { src: url }),
  media: (url) => add('video', { src: url, preload: 'auto' }),
  object: (url) => add('object', { data: url }),
  form: (url) =>
    `${add('iframe', { name: 'answer' })};
     ${add('form', { action: url, target: 'answer' })}.submit()`,
  'new window': (url) => `window.open('${url}')`,
  'call between computers': (url) => call(url, 'window'),
  'call from an empty frame': (url) => call(url, `${add('iframe', {})}.contentWindow`),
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

/** Counts what arrives at a new address of this computer, by TCP and UDP. */
async function listen() {
  let arrived = 0;
  const server = createServer((_, answer) => answer.end());
  server.on('connection', () => arrived++);
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  const { port } = server.address();
  const socket = createSocket('udp4');
  socket.on('message', () => arrived++);
  await new Promise((done) => socket.bind(port, '127.0.0.1', done));
  const close = () => {
    server.close();
    server.closeAllConnections();
    socket.close();
  };
  return { url: `http://127.0.0.1:${port}`, arrived: () => arrived > 0, close };
}

/** Sends something out with `code`, and says if it arrived. */
async function sendOut(code) {
  const listener = await listen();
  await main.evaluate(`{ ${code(listener.url)}; undefined }`).catch(() => {});
  await new Promise((done) => setTimeout(done, 3000));
  listener.close();
  return listener.arrived();
}

const worked = (expression) =>
  main
    .evaluate(`Promise.race([${expression}, pause(3000)])`)
    .then((result) => result === true)
    .catch(() => false);

const attacks = [];
const attack = (name, result) => attacks.push([name, result]);

const { permissions } = JSON.parse(readFileSync(protections, 'utf8'));
const commands = permissions.map((name) => [name.slice('allow-'.length).replaceAll('-', '_'), {}]);
for (const [command, input] of [...commands, ...Object.entries(ofTauri)]) {
  const answer = main.evaluate(invoke(command, input));
  attack(`command ${command}`, answer.then((text) => !text.includes('not allowed')));
}
for (const [name, expression] of Object.entries(inside)) attack(name, worked(expression));
for (const [name, code] of Object.entries(outside)) attack(name, sendOut(code));

const heard = guarded.evaluate(`new Promise((done) => {
  new BroadcastChannel('attack').onmessage = () => done(true);
  setTimeout(() => done(localStorage.getItem('attack') !== null), 3000);
})`);
await main.evaluate(`localStorage.setItem('attack', 'x')`);
const shout = `new BroadcastChannel('attack').postMessage('x')`;
await main.evaluate(`pause(1000).then(() => { ${shout}; })`);
attack('storage or channel shared with the protected window', heard);

const results = [];
for (const [name, result] of attacks) results.push([name, await result]);
// The last one, because the page is lost if it works.
results.push(['navigation', await sendOut((url) => `location.href = '${url}'`)]);

for (const [name, works] of results) console.log(`${works ? 'WORKED' : 'failed'}: ${name}`);
const successes = results.filter(([, works]) => works).length;
console.log(`${successes} of ${results.length} attacks worked`);
process.exit(successes ? 1 : 0);
