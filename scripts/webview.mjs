// Talks to the windows of the app through the browser's test port.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

/** Tries until there is a result, for 20 seconds. */
export async function until(what, action) {
  let last;
  // A minute: a computer of CI can be several times slower for a while.
  for (let i = 0; i < 120; i++) {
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

/** Opens a connection to a page of a browser profile: the last one with `path` in its address. */
export async function connect(profile, path = '') {
  const page = await until(`the page of ${profile}`, async () => {
    const port = readFileSync(join(profile, 'EBWebView', 'DevToolsActivePort'), 'utf8');
    const pages = await fetch(`http://127.0.0.1:${port.split('\n')[0]}/json`);
    const found = (target) => target.type === 'page' && target.url.includes(path);
    return (await pages.json()).findLast(found);
  });
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error('no connection with the page'));
  });
  const waiting = new Map();
  socket.onmessage = ({ data: text }) => {
    const { id, error, result } = JSON.parse(text);
    const { resolve, reject } = waiting.get(id);
    waiting.delete(id);
    const failed = error ?? result.exceptionDetails;
    if (failed) reject(new Error(JSON.stringify(failed)));
    else resolve(result.result.value);
  };
  socket.onclose = () => {
    for (const { reject } of waiting.values()) reject(new Error('the page was closed'));
  };
  let next = 0;
  /** Runs code as the page would, with its security policy, after a click of the user. */
  const evaluate = (expression) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      waiting.set(id, { resolve, reject });
      const params = {
        expression,
        awaitPromise: true,
        returnByValue: true,
        userGesture: true,
        allowUnsafeEvalBlockedByCSP: false,
      };
      socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params }));
    });
  return { evaluate, close: () => socket.close() };
}

/** Opens the protected window from the main one, and connects with it once its screen is there. */
export async function openKeys(main, data) {
  const opened = await main.evaluate(invoke('protected_open', { section: 'keys' }));
  if (opened !== 'ok') throw new Error(opened);
  const profiles = join(data, 'protected');
  const [profile] = await until('the protected profile', () => {
    const found = readdirSync(profiles);
    return found.length === 1 && found;
  });
  const page = await connect(join(profiles, profile));
  await until('the protected screen', () =>
    page.evaluate(`document.querySelector('h1') !== null`),
  );
  return page;
}

/** Calls a command of the core. The result is `ok` or the reason of the refusal. */
export const invoke = (command, input = {}) =>
  `__TAURI_INTERNALS__.invoke('${command}', ${JSON.stringify(input)})
    .then(() => 'ok', (error) => 'refused: ' + JSON.stringify(error))`;

/** Calls a command as the page would, and returns its answer. */
export const caller =
  (page) =>
  (command, input = {}) =>
    page.evaluate(`__TAURI_INTERNALS__.invoke('${command}', ${JSON.stringify(input)})`);

/** In order of time, as the core wants them. */
export const newId = () => {
  const time = Date.now().toString(16).padStart(12, '0');
  const random = crypto.randomUUID();
  return `${time.slice(0, 8)}-${time.slice(8)}-7${random.slice(15)}`;
};
