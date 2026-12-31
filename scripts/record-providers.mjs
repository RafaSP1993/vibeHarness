// Records real replies of each provider for the tests, and checks what its documentation does not
// say. Only invented data. It costs less than 1 USD per provider.
//
//   node scripts/record-providers.mjs <anthropic|openai|gemini> [case]
//   node scripts/record-providers.mjs ollama <installed model> [case]
//
// It asks for the key without showing it. The key is never written anywhere.
import { mkdir, writeFile } from 'node:fs/promises';

const [provider, ...rest] = process.argv.slice(2);
const local = provider === 'ollama' ? rest.shift() : undefined;
const only = rest[0];

const CAFE = 'Responde solo con esta frase: El café está listo ☕, señora Núñez.';
const SUM = '¿Cuánto es 17 por 23? Responde en una frase corta.';
const COUNT = 'Cuenta del uno al cien con palabras.';
const PROOF = 'Demuestra que la raíz de 2 es irracional.';
const HARD =
  'Halla todos los enteros positivos n menores que 2000 tales que n² + n + 41 no es primo, ' +
  'y explica por qué ocurre en cada caso. Compruébalo antes de responder.';
const RULES = 'Eres un ayudante de pruebas. Responde siempre en español y en pocas palabras.';
const OTHER_RULES = 'Eres un ayudante de pruebas. Responde siempre en francés.';
const LONG = 'uno dos tres '.repeat(600_000);
// Enough to be cached by every provider.
const BOOK = Array.from({ length: 900 }, (_, line) => `Regla inventada ${line}: di «sí».`).join('\n');

const text = (value) => [{ type: 'text', text: value }];

/** How to talk to each one. `items` are messages, in its own format. */
const providers = {
  anthropic: {
    variable: 'ANTHROPIC_API_KEY',
    url: 'https://api.anthropic.com/v1/messages',
    headers: (key) => ({ 'x-api-key': key, 'anthropic-version': '2026-10-21' }),
    models: ['claude-opus-5-6', 'claude-sonnet-5-6', 'claude-haiku-5-5'],
    user: (value) => ({ role: 'user', content: value }),
    foreign: (value) => ({ role: 'assistant', content: value }),
    body: (model, items, { rules = RULES, most = 2000, effort = 'medium', stream = false } = {}) => ({
      model,
      max_tokens: most,
      stream,
      system: [{ type: 'text', text: rules, cache_control: { type: 'ephemeral' } }],
      cache_control: { type: 'ephemeral' },
      thinking: { type: 'adaptive', display: 'summarized' },
      output_config: { effort },
      messages: items,
    }),
    reply: (answer) => [{ role: 'assistant', content: answer.content }],
    withoutReasoning: (items) =>
      items.map((item) =>
        Array.isArray(item.content)
          ? { ...item, content: item.content.filter((block) => !block.type.includes('thinking')) }
          : item,
      ),
    kinds: (answer) => answer.content?.map((block) => block.type),
    ended: (answer) => answer.stop_reason,
  },
  openai: {
    variable: 'OPENAI_API_KEY',
    url: 'https://api.openai.com/v1/responses',
    headers: (key) => ({ authorization: `Bearer ${key}` }),
    models: ['gpt-6.3-astra', 'gpt-6.2-sol', 'gpt-6-luna'],
    user: (value) => ({ role: 'user', content: value }),
    foreign: (value) => ({ role: 'assistant', content: value }),
    body: (model, items, { rules = RULES, most = 2000, effort = 'medium', stream = false } = {}) => ({
      model,
      instructions: rules,
      input: items,
      stream,
      store: false,
      max_output_tokens: most,
      reasoning: { effort, summary: 'auto' },
      service_tier: 'default',
    }),
    reply: (answer) => answer.output,
    withoutReasoning: (items) => items.filter((item) => item.type !== 'reasoning'),
    kinds: (answer) =>
      answer.output?.map((item) =>
        [item.type, item.phase, item.encrypted_content && 'encrypted'].filter(Boolean).join(' '),
      ),
    ended: (answer) => [answer.status, answer.incomplete_details?.reason].filter(Boolean).join(' '),
  },
  gemini: {
    variable: 'GEMINI_API_KEY',
    url: 'https://generativelanguage.googleapis.com/v1beta/interactions',
    headers: (key) => ({ 'x-goog-api-key': key }),
    models: ['gemini-4-carbon', 'gemini-4-hydrogen', 'gemini-3.8-flash'],
    user: (value) => ({ type: 'user_input', content: text(value) }),
    foreign: (value) => ({ type: 'model_output', content: text(value) }),
    body: (model, items, { rules = RULES, most = 2000, effort = 'medium', stream = false } = {}) => ({
      model,
      system_instruction: rules,
      input: items,
      stream,
      store: false,
      generation_config: {
        thinking_level: effort,
        thinking_summaries: 'auto',
        max_output_tokens: most,
      },
    }),
    reply: (answer) => answer.steps ?? answer.outputs ?? [],
    withoutReasoning: (items) => items.filter((item) => item.type !== 'thought'),
    kinds: (answer) =>
      (answer.steps ?? answer.outputs)?.map((step) =>
        [step.type, step.signature && 'signed'].filter(Boolean).join(' '),
      ),
    ended: (answer) => answer.status,
  },
  ollama: {
    url: 'http://127.0.0.1:11434/api/chat',
    headers: () => ({}),
    models: [local, local, local],
    user: (value) => ({ role: 'user', content: value }),
    foreign: (value) => ({ role: 'assistant', content: value }),
    body: (model, items, { rules = RULES, most = 500, stream = false } = {}) => ({
      model,
      messages: [{ role: 'system', content: rules }, ...items],
      stream,
      // An error, instead of cutting the conversation in silence.
      truncate: false,
      shift: false,
      options: { num_ctx: 4096, num_predict: most },
    }),
    reply: (answer) => [answer.message],
    kinds: (answer) => Object.keys(answer.message ?? {}),
    ended: (answer) => answer.done_reason,
  },
};

const service = providers[provider];
if (!service || (provider === 'ollama' && !local)) {
  console.error('node scripts/record-providers.mjs <anthropic|openai|gemini|ollama <model>> [case]');
  process.exit(1);
}
const [strong, middle, cheap] = service.models;
const key = service.variable ? await readKey() : undefined;
const folder = new URL(`../crates/providers/src/fixtures/${provider}/`, import.meta.url);

const one = (value) => [service.user(value)];
const streamed = (model, value, more) => service.body(model, one(value), { stream: true, ...more });

/** The replies that the tests read, as they come. */
const cases = {
  text: streamed(cheap, CAFE),
  reasoning: streamed(strong, SUM),
  cut: streamed(cheap, COUNT, { most: provider === 'openai' ? 16 : 12 }),
  'only-reasoning': streamed(strong, PROOF, { most: 40, effort: 'high' }),
  'error-model': streamed(`${cheap}-no-such-model`, 'Hola'),
  'error-field': streamed(cheap, 'Hola', { most: -1 }),
  'error-too-long': streamed(cheap, LONG),
  'error-key': streamed(cheap, 'Hola'),
};

/** What the documentation does not say. Only results are written, never texts. */
const checks = {
  async 'two messages of the user in a row'() {
    return summary(await ask(cheap, [...one('Hola'), service.user('¿Qué tal?')]));
  },
  async 'a reply of another provider'() {
    const items = [...one(SUM), service.foreign('Son 391.'), service.user('Súmale uno.')];
    return summary(await ask(strong, items));
  },
  async 'several turns with their reasoning, and the cache'() {
    const rules = `${RULES}\n${BOOK}`;
    const turns = [];
    let items = [];
    for (const value of [SUM, 'Súmale uno.', 'Ahora divídelo entre dos.']) {
      items.push(service.user(value));
      const answer = await ask(strong, items, { rules });
      turns.push(summary(answer));
      if (answer.status !== 200) break;
      items = items.concat(service.reply(answer.body));
    }
    return turns;
  },
  async 'reasoning after new instructions'() {
    const history = await talk(strong);
    const changed = { rules: OTHER_RULES };
    return {
      with: summary(await ask(strong, history, changed)),
      without: service.withoutReasoning
        ? summary(await ask(strong, service.withoutReasoning(history), changed))
        : undefined,
    };
  },
  async 'reasoning of another model of the same provider'() {
    const history = await talk(strong);
    return {
      [middle]: summary(await ask(middle, history)),
      [cheap]: summary(await ask(cheap, history)),
    };
  },
  async 'the longest silence, in seconds'() {
    const started = Date.now();
    const answer = await send(streamed(strong, HARD, { most: 8000, effort: 'high' }));
    let [last, longest] = [started, 0];
    if (answer.body) {
      for await (const _ of answer.body) {
        longest = Math.max(longest, Date.now() - last);
        last = Date.now();
      }
    }
    const seconds = (time) => Math.round(time / 100) / 10;
    return { status: answer.status, longest: seconds(longest), total: seconds(last - started) };
  },
};

/** A turn, and another question. */
async function talk(model) {
  const items = one(PROOF);
  const answer = await ask(model, items);
  if (answer.status !== 200) throw new Error(`the first turn failed: ${answer.status}`);
  return [...items, ...service.reply(answer.body), service.user('Resúmelo en una frase.')];
}

async function ask(model, items, more) {
  const answer = await send(service.body(model, items, more));
  return { status: answer.status, body: await answer.json().catch(() => ({})) };
}

function summary({ status, body }) {
  if (status !== 200) return { status, error: body.error ?? body };
  const { eval_count, prompt_eval_count } = body;
  const usage = body.usage ?? { eval_count, prompt_eval_count };
  return { status, ended: service.ended(body), kinds: service.kinds(body), usage };
}

function send(body, used = key) {
  const headers = { 'content-type': 'application/json' };
  // Without a key, a proxy can add it.
  if (used) Object.assign(headers, service.headers(used));
  else if (provider === 'anthropic') headers['anthropic-version'] = '2026-10-21';
  return fetch(service.url, { method: 'POST', headers, body: JSON.stringify(body) });
}

/** The repository is public: nothing of the account can be in a file. */
function clean(content) {
  const hidden = content
    .replace(/\b(org|proj|user|req|acct)[-_][A-Za-z0-9]{6,}/g, '$1-HIDDEN')
    .replace(/\bprojects\/[\w-]+/g, 'projects/HIDDEN')
    .replace(/\bproject_number:\d+/g, 'project_number:HIDDEN');
  return key ? hidden.replaceAll(key, 'HIDDEN') : hidden;
}

async function readKey() {
  const saved = process.env[service.variable];
  if (saved || !process.stdin.isTTY) return saved;
  process.stdout.write(`Clave de ${provider} (no se verá al escribirla): `);
  process.stdin.setRawMode(true).setEncoding('utf8');
  let typed = '';
  for await (const piece of process.stdin) {
    for (const letter of piece) {
      if (letter === '\u0003') process.exit(1);
      if (letter === '\r' || letter === '\n') {
        process.stdin.setRawMode(false).pause();
        console.log();
        return typed.trim();
      }
      typed = letter === '\u007f' || letter === '\b' ? typed.slice(0, -1) : typed + letter;
    }
  }
}

const pause = () => new Promise((done) => setTimeout(done, 1500));

await mkdir(folder, { recursive: true });
for (const [name, body] of Object.entries(cases)) {
  if (only && only !== name) continue;
  // It has no key, and accepts any limit.
  if (provider === 'ollama' && ['error-key', 'error-field'].includes(name)) continue;
  const answer = await send(body, name === 'error-key' ? 'INVENTED-KEY' : key);
  const content = await answer.text();
  console.log(name, answer.status, content.length);
  // An error starts with its status.
  const start = answer.ok ? '' : `${answer.status}\n`;
  await writeFile(new URL(`${name}.txt`, folder), start + clean(content));
  await pause();
}
if (!only || only === 'checks') {
  const results = {};
  for (const [name, check] of Object.entries(checks)) {
    results[name] = await check().catch((error) => ({ failed: error.message }));
    console.log(name, clean(JSON.stringify(results[name], null, 2)));
    await pause();
  }
  const content = `${JSON.stringify(results, null, 2)}\n`;
  await writeFile(new URL('checks.json', folder), clean(content));
}
