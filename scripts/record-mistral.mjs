// Records real replies of Mistral for the tests, with invented data. It costs less than 0.05 USD.
// node scripts/record-mistral.mjs [name]
import { writeFile } from 'node:fs/promises';

const folder = new URL('../crates/providers/src/fixtures/mistral/', import.meta.url);
const large = 'mistral-large-4-0';
const small = 'mistral-small-2603';
const ask = (model, content, more) => ({
  model,
  messages: [{ role: 'user', content }],
  stream: true,
  max_tokens: 1000,
  service_tier: 'standard_only',
  ...more,
});

const cases = {
  text: ask(small, 'Responde solo con esta frase: El café está listo ☕, señora Núñez.'),
  reasoning: ask(large, '¿Cuánto es 17 por 23? Responde en una frase corta.'),
  cut: ask(small, 'Cuenta del uno al cien con palabras.', { max_tokens: 12 }),
  'only-reasoning': ask(large, 'Demuestra que la raíz de 2 es irracional.', { max_tokens: 20 }),
  'error-model': ask('mistral-no-such-model', 'Hola'),
  'error-field': ask(small, 'Hola', { max_tokens: -1 }),
  'error-roles': ask(small, 'Hola', { messages: [] }),
  'error-too-long': ask(small, 'uno dos tres '.repeat(120_000)),
};

const key = process.env.MISTRAL_API_KEY;
const only = process.argv[2];
for (const [name, body] of Object.entries(cases)) {
  if (only && only !== name) continue;
  const headers = { 'content-type': 'application/json' };
  if (key) headers.authorization = `Bearer ${key}`;
  const answer = await fetch('https://api.mistral.ai/v1/chat/completions', {
    method: 'POST',
    headers,
    body: JSON.stringify(body),
  });
  const bytes = Buffer.from(await answer.arrayBuffer());
  console.log(name, answer.status, bytes.length);
  // An error starts with its status.
  const start = answer.ok ? '' : `${answer.status}\n`;
  await writeFile(new URL(`${name}.txt`, folder), Buffer.concat([Buffer.from(start), bytes]));
  await new Promise((done) => setTimeout(done, 1500));
}
